//! The open room's timeline: each message's sender, time and text, oldest first.

use iced::Element;
use iced::widget::{column, row, scrollable, text};
use photon_api::frontend::TimelineView;
use photon_api::timeline::TimelineVm;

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
            if let Some(day) = &message.day {
                lines = lines.push(text(day.as_ref()).size(12));
            }
            let mut head = row![
                text(message.sender.as_ref()).size(14),
                text(message.time.as_ref()).size(12)
            ]
            .spacing(8);
            if let Some(status) = message.status {
                head = head.push(text(status.label()).size(12));
            }
            lines = lines.push(column![head, text(message.body.as_ref())].spacing(2));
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
