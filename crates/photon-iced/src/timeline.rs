//! The open room's timeline: each message's sender, time and text, oldest first.

use std::sync::Arc;

use iced::Element;
use iced::widget::{button, column, mouse_area, row, scrollable, text};
use photon_api::capabilities::{CanEdit, CanRedact};
use photon_api::drafts::MentionSpan;
use photon_api::{EventId, UserId};
use photon_api::frontend::TimelineView;
use photon_api::parts::{RowActions, RowParts};
use photon_api::timeline::{Attachment, ReactionChip, RowKind, SendStatus, ThreadLink, TimelineVm};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The reactions a message's action bar offers, one press each.
pub const QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The label of the button that opens and closes a message's action bar.
pub const ACTIONS_LABEL: &str = "⋯";

/// What the timeline reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineMsg {
    /// The pointer moved onto the row with this id.
    Hover(Arc<str>),
    /// The pointer left the row with this id.
    Unhover(Arc<str>),
    /// Open or close the action bar of the row with this id, from the keyboard or a click.
    ToggleActions(Arc<str>),
    /// Add this account's `key` reaction to `event`, or take it back.
    React { event: EventId, key: Arc<str> },
    /// Answer `event`, which `sender` sent, in the composer.
    Reply { event: EventId, sender: Arc<str> },
    /// Change the text of `event`, which says `body`, in the composer.
    Edit {
        event: EventId,
        body: Arc<str>,
        cap: CanEdit,
    },
    /// Ask whether to delete `event`, whose text begins `preview`.
    AskDelete {
        event: EventId,
        preview: Arc<str>,
        cap: CanRedact,
    },
    /// The delete card's Delete: delete the message it shows.
    ConfirmDelete,
    /// The delete card's Cancel, Escape, or a click outside it.
    CancelDelete,
}

/// The message the delete card asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingDelete {
    event: EventId,
    preview: Arc<str>,
    cap: CanRedact,
}

/// The delete card's title.
pub const DELETE_TITLE: &str = "Delete this message?";
/// The line under the delete card's buttons.
pub const DELETE_HINT: &str = "Deleting cannot be undone.";

/// What the timeline asks of the rest of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineRequest {
    /// Toggle this account's `key` reaction on `event`, in the core.
    React { event: EventId, key: Arc<str> },
    /// Point the composer's reply at `event`, from `sender`.
    Reply { event: EventId, sender: Arc<str> },
    /// Edit `event`, which says `body`, in the composer.
    Edit {
        event: EventId,
        body: Arc<str>,
        cap: CanEdit,
    },
    /// Delete `event`, which the user may delete and said yes to.
    Delete { event: EventId, cap: CanRedact },
}

/// The timeline as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct TimelineArea {
    timeline: TimelineVm,
    /// The row under the pointer, whose action bar shows.
    hovered: Option<Arc<str>>,
    /// The row whose action bar was opened with its button; it stays open until closed.
    pinned: Option<Arc<str>>,
    /// The message the delete card asks about, while it is open.
    deleting: Option<PendingDelete>,
}

impl TimelineView for TimelineArea {
    fn show_timeline(&mut self, timeline: &TimelineVm) {
        self.timeline.clone_from(timeline);
    }
}

impl TimelineArea {
    /// Act on a timeline message that changes only what is drawn. One for another area or the
    /// core is handed back.
    pub fn update(&mut self, message: TimelineMsg) -> Option<TimelineRequest> {
        match message {
            TimelineMsg::Hover(row) => self.hovered = Some(row),
            TimelineMsg::Unhover(row) => {
                if self.hovered.as_ref() == Some(&row) {
                    self.hovered = None;
                }
            }
            TimelineMsg::ToggleActions(row) => {
                self.pinned = if self.pinned.as_ref() == Some(&row) {
                    None
                } else {
                    Some(row)
                };
            }
            TimelineMsg::React { event, key } => {
                return Some(TimelineRequest::React { event, key });
            }
            TimelineMsg::Reply { event, sender } => {
                self.pinned = None;
                return Some(TimelineRequest::Reply { event, sender });
            }
            TimelineMsg::Edit { event, body, cap } => {
                self.pinned = None;
                return Some(TimelineRequest::Edit { event, body, cap });
            }
            TimelineMsg::AskDelete {
                event,
                preview,
                cap,
            } => {
                self.pinned = None;
                self.deleting = Some(PendingDelete {
                    event,
                    preview,
                    cap,
                });
            }
            TimelineMsg::ConfirmDelete => {
                let PendingDelete { event, cap, .. } = self.deleting.take()?;
                return Some(TimelineRequest::Delete { event, cap });
            }
            TimelineMsg::CancelDelete => self.deleting = None,
        }
        None
    }

    /// The newest message this account can still edit: its event, its text and the power to
    /// edit it. Up in the empty composer edits it.
    #[must_use]
    pub fn last_editable(&self) -> Option<(EventId, Arc<str>, CanEdit)> {
        self.timeline.rows.iter().rev().find_map(|row| {
            let event = row.event_id.clone()?;
            Some((event, Arc::clone(&row.body), row.edit?))
        })
    }

    /// Whether the delete card is open.
    #[must_use]
    pub const fn is_deleting(&self) -> bool {
        self.deleting.is_some()
    }

    /// The delete card: what it deletes, Delete and Cancel. Nothing while it is closed.
    #[must_use]
    pub fn delete_card(&self) -> Option<Element<'_, Message>> {
        let pending = self.deleting.as_ref()?;
        let delete = Message::Timeline(TimelineMsg::ConfirmDelete);
        let cancel = Message::Timeline(TimelineMsg::CancelDelete);
        let card = column![
            text(DELETE_TITLE).size(18),
            text(pending.preview.to_string()),
            row![
                focusable_button(text("Delete"), delete).style(button::danger),
                focusable_button(text("Cancel"), cancel).style(button::secondary),
            ]
            .spacing(8),
            text(DELETE_HINT).size(12),
        ]
        .spacing(12);
        Some(
            iced::widget::container(card)
                .padding(16)
                .style(iced::widget::container::rounded_box)
                .into(),
        )
    }

    /// Whether the action bar of the row with this id shows.
    fn bar_open(&self, row: &str) -> bool {
        [&self.hovered, &self.pinned]
            .into_iter()
            .any(|open| open.as_deref() == Some(row))
    }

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
            let mut parts = RowLines {
                lines: Vec::new(),
                id: &message.id,
                event: message.event_id.as_ref(),
                bar_open: self.bar_open(&message.id),
                sender: None,
                body: None,
            };
            message.draw(&mut parts);
            let id = &message.id;
            lines = lines.push(
                mouse_area(column(parts.lines).spacing(2))
                    .on_enter(Message::Timeline(TimelineMsg::Hover(Arc::clone(id))))
                    .on_exit(Message::Timeline(TimelineMsg::Unhover(Arc::clone(id)))),
            );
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

/// One row's pieces as lines, in the order the row hands them over.
struct RowLines<'a> {
    lines: Vec<Element<'a, Message>>,
    /// The row's id, which its action bar button names.
    id: &'a Arc<str>,
    /// The row's event, which its reaction chips act on; `None` for a local echo.
    event: Option<&'a EventId>,
    /// The row's action bar shows.
    bar_open: bool,
    /// Who sent the row, once its header is drawn, kept only while the bar shows; a reply
    /// names them.
    sender: Option<Arc<str>>,
    /// What the row says, once its body is drawn, kept only while the bar shows; the delete
    /// card shows it.
    body: Option<Arc<str>>,
}

impl RowParts for RowLines<'_> {
    fn row(&mut self, _id: &str, _kind: RowKind) {}

    fn day(&mut self, day: &str) {
        self.push(text(day.to_owned()).size(12));
    }

    fn header(&mut self, sender: &str, sender_id: &UserId, time: &str) {
        if self.bar_open {
            self.sender = Some(Arc::from(sender));
        }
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
        if self.bar_open {
            self.body = Some(Arc::from(body));
        }
        self.push(text(body.to_owned()));
    }

    fn attachment(&mut self, attachment: &Attachment) {
        let (Attachment::Image { name, .. } | Attachment::File { name, .. }) = attachment;
        self.push(text(name.to_string()).size(12));
    }

    fn reactions(&mut self, chips: &[ReactionChip]) {
        let Some(event) = self.event else {
            // Nothing can act on a local echo yet: its chips are words.
            let labels: Vec<&str> = chips.iter().map(|chip| &*chip.label).collect();
            self.push(text(labels.join("  ")).size(12));
            return;
        };
        let chips = chips.iter().map(|chip| {
            let press = Message::Timeline(TimelineMsg::React {
                event: event.clone(),
                key: Arc::clone(&chip.key),
            });
            // Filled when this account is one of the reactors, so pressing takes it back.
            let style = if chip.mine {
                button::primary
            } else {
                button::secondary
            };
            focusable_button(text(chip.label.to_string()).size(12), press)
                .style(style)
                .into()
        });
        self.push(row(chips).spacing(4));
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

    fn actions(&mut self, actions: RowActions<'_>) {
        let Some(event) = actions.event_id else {
            return;
        };
        let toggle = Message::Timeline(TimelineMsg::ToggleActions(Arc::clone(self.id)));
        let mut bar =
            row![focusable_button(text(ACTIONS_LABEL).size(12), toggle).style(button::text)]
                .spacing(4);
        if self.bar_open {
            for key in QUICK_REACTIONS {
                let press = Message::Timeline(TimelineMsg::React {
                    event: event.clone(),
                    key: Arc::from(key),
                });
                bar = bar.push(focusable_button(text(key).size(12), press).style(button::text));
            }
            let reply = Message::Timeline(TimelineMsg::Reply {
                event: event.clone(),
                sender: self.sender.clone().unwrap_or_else(|| Arc::from("")),
            });
            bar = bar.push(focusable_button(text("Reply").size(12), reply).style(button::text));
            if let Some(cap) = actions.edit {
                let edit = Message::Timeline(TimelineMsg::Edit {
                    event: event.clone(),
                    body: self.body.clone().unwrap_or_else(|| Arc::from("")),
                    cap: *cap,
                });
                bar = bar.push(focusable_button(text("Edit").size(12), edit).style(button::text));
            }
            if let Some(cap) = actions.redact {
                let ask = Message::Timeline(TimelineMsg::AskDelete {
                    event: event.clone(),
                    preview: self.body.clone().unwrap_or_else(|| Arc::from("")),
                    cap: *cap,
                });
                bar = bar.push(focusable_button(text("Delete").size(12), ask).style(button::text));
            }
        }
        self.push(bar);
    }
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
            edit: None,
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

    fn reacted(event: &str, reactions: &[(&str, bool)]) -> TimelineRow {
        TimelineRow {
            id: Arc::from(format!("item-{event}")),
            event_id: Some(EventId::new(format!("${event}"))),
            quote: None,
            reactions: reactions
                .iter()
                .map(|(key, mine)| ReactionChip {
                    key: Arc::from(*key),
                    label: Arc::from(format!("{key} 2")),
                    mine: *mine,
                })
                .collect(),
            ..row_with("", false)
        }
    }

    fn area_with(rows: Vec<TimelineRow>) -> TimelineArea {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: rows.into(),
            ..TimelineVm::default()
        });
        area
    }

    /// What clicking `label` sends, leaving out the pointer entering and leaving rows.
    fn click(area: &TimelineArea, label: &str) -> Vec<Message> {
        let mut ui = simulator(area.view());
        if ui.click(label).is_err() {
            return Vec::new();
        }
        ui.into_messages()
            .filter(|message| {
                !matches!(
                    message,
                    Message::Timeline(TimelineMsg::Hover(_) | TimelineMsg::Unhover(_))
                )
            })
            .collect()
    }

    fn react(event: &str, key: &str) -> Message {
        Message::Timeline(TimelineMsg::React {
            event: EventId::new(format!("${event}")),
            key: Arc::from(key),
        })
    }

    #[test]
    fn pressing_a_reaction_chip_toggles_that_reaction() {
        let area = area_with(vec![reacted("e1", &[("👍", true), ("🎉", false)])]);
        assert_eq!(click(&area, "👍 2"), vec![react("e1", "👍")]);
        assert_eq!(click(&area, "🎉 2"), vec![react("e1", "🎉")]);
    }

    #[test]
    fn a_local_echo_shows_its_chips_but_nothing_presses_them() {
        let mut echo = reacted("e1", &[("👍", true)]);
        echo.event_id = None;
        let area = area_with(vec![echo]);
        assert!(shows(&area, "👍 2"), "the chip is not shown");
        assert!(
            click(&area, "👍 2").is_empty(),
            "a local echo was reacted to"
        );
        assert!(
            click(&area, ACTIONS_LABEL).is_empty(),
            "a local echo has actions"
        );
    }

    #[test]
    fn the_quick_reactions_show_once_the_bar_is_opened() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        assert!(!shows(&area, "😂"), "the bar shows before it is opened");
        assert_eq!(
            click(&area, ACTIONS_LABEL),
            vec![Message::Timeline(TimelineMsg::ToggleActions(Arc::from(
                "item-e1"
            )))]
        );
        assert_eq!(
            area.update(TimelineMsg::ToggleActions(Arc::from("item-e1"))),
            None
        );
        for key in QUICK_REACTIONS {
            assert_eq!(click(&area, key), vec![react("e1", key)], "{key}");
        }
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(!shows(&area, "😂"), "a second press does not close the bar");
    }

    #[test]
    fn hovering_a_row_opens_its_bar_and_leaving_it_closes_it() {
        let mut area = area_with(vec![reacted("e1", &[]), reacted("e2", &[])]);
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e1")));
        assert!(area.bar_open("item-e1"));
        // The next row is entered before the last is left.
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e2")));
        let _ = area.update(TimelineMsg::Unhover(Arc::from("item-e1")));
        assert!(area.bar_open("item-e2"), "leaving one row closed the next");
        assert!(!area.bar_open("item-e1"));
        let _ = area.update(TimelineMsg::Unhover(Arc::from("item-e2")));
        assert!(!area.bar_open("item-e2"));
    }

    #[test]
    fn reply_in_the_bar_names_the_message_and_its_sender_and_closes_the_bar() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        assert!(
            click(&area, "Reply").is_empty(),
            "Reply shows before the bar opens"
        );
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        let reply = TimelineMsg::Reply {
            event: EventId::new("$e1"),
            sender: Arc::from("Alice"),
        };
        assert_eq!(
            click(&area, "Reply"),
            vec![Message::Timeline(reply.clone())]
        );
        assert_eq!(
            area.update(reply),
            Some(TimelineRequest::Reply {
                event: EventId::new("$e1"),
                sender: Arc::from("Alice"),
            })
        );
        assert!(!area.bar_open("item-e1"), "the bar stays open after Reply");
    }

    fn own(event: &str) -> TimelineRow {
        TimelineRow {
            body: Arc::from("oops, wrong room"),
            redact: Some(CanRedact::granted()),
            ..reacted(event, &[])
        }
    }

    #[test]
    fn delete_asks_on_a_card_and_only_yes_deletes() {
        let mut area = area_with(vec![own("e1")]);
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        let ask = TimelineMsg::AskDelete {
            event: EventId::new("$e1"),
            preview: Arc::from("oops, wrong room"),
            cap: CanRedact::granted(),
        };
        assert_eq!(click(&area, "Delete"), vec![Message::Timeline(ask.clone())]);
        assert_eq!(area.update(ask.clone()), None, "asking deleted at once");
        assert!(
            !area.bar_open("item-e1"),
            "the bar stays open behind the card"
        );

        let Some(card) = area.delete_card() else {
            return assert!(area.is_deleting(), "no delete card");
        };
        let mut ui = simulator(card);
        assert!(ui.find(DELETE_TITLE).is_ok(), "the card has no title");
        assert!(
            ui.find("oops, wrong room").is_ok(),
            "the card does not show the message"
        );
        assert!(ui.click("Cancel").is_ok(), "the card has no Cancel");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::Timeline(TimelineMsg::CancelDelete)]
        );

        assert_eq!(area.update(TimelineMsg::CancelDelete), None);
        assert!(!area.is_deleting(), "Cancel left the card open");
        assert_eq!(
            area.update(TimelineMsg::ConfirmDelete),
            None,
            "a closed card deleted"
        );

        let _ = area.update(ask);
        assert_eq!(
            area.update(TimelineMsg::ConfirmDelete),
            Some(TimelineRequest::Delete {
                event: EventId::new("$e1"),
                cap: CanRedact::granted(),
            })
        );
        assert!(!area.is_deleting(), "the card outlived its Delete");
    }

    #[test]
    fn a_message_the_user_may_not_delete_offers_no_delete() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(click(&area, "Delete").is_empty());
        assert!(area.delete_card().is_none());
    }

    #[test]
    fn a_reaction_is_handed_to_the_shell() {
        let mut area = TimelineArea::default();
        assert_eq!(
            area.update(TimelineMsg::React {
                event: EventId::new("$e1"),
                key: Arc::from("👍"),
            }),
            Some(TimelineRequest::React {
                event: EventId::new("$e1"),
                key: Arc::from("👍")
            })
        );
    }

    fn editable(event: &str, body: &str) -> TimelineRow {
        TimelineRow {
            body: Arc::from(body),
            edit: Some(CanEdit::granted()),
            ..reacted(event, &[])
        }
    }

    #[test]
    fn edit_in_the_bar_hands_the_message_and_its_text_to_the_composer() {
        let mut area = area_with(vec![editable("e1", "lunch at 12?")]);
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        let edit = TimelineMsg::Edit {
            event: EventId::new("$e1"),
            body: Arc::from("lunch at 12?"),
            cap: CanEdit::granted(),
        };
        assert_eq!(click(&area, "Edit"), vec![Message::Timeline(edit.clone())]);
        assert_eq!(
            area.update(edit),
            Some(TimelineRequest::Edit {
                event: EventId::new("$e1"),
                body: Arc::from("lunch at 12?"),
                cap: CanEdit::granted(),
            })
        );
        assert!(!area.bar_open("item-e1"), "the bar stays open after Edit");
    }

    #[test]
    fn a_message_the_user_may_not_edit_offers_no_edit() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(click(&area, "Edit").is_empty());
    }

    #[test]
    fn the_last_editable_message_is_the_newest_one_the_user_may_edit() {
        assert_eq!(TimelineArea::default().last_editable(), None);
        let echo = TimelineRow {
            event_id: None,
            ..editable("e3", "sending")
        };
        let area = area_with(vec![
            editable("e1", "first"),
            editable("e2", "second"),
            reacted("e4", &[]),
            echo,
        ]);
        assert_eq!(
            area.last_editable(),
            Some((EventId::new("$e2"), Arc::from("second"), CanEdit::granted()))
        );
    }
}
