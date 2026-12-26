//! The messages saved for later: their list, and the line in a message's menu that saves it.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::reminders::ReminderRow;
use photon_api::reminders::RemindersVm;
use photon_api::saved::SaveFailed;
use photon_api::saved::SavedRow;
use photon_api::saved::SavedVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::remind::REMIND_ME;
use crate::remind::RemindMsg;
use crate::shell::Message;
use crate::trust;

/// The menu's line for a message that is not saved.
pub const SAVE: &str = "Save for later";
/// The menu's line for one that is.
pub const UNSAVE: &str = "Remove from saved";
/// The room list's line that opens the list.
pub const SAVED_MESSAGES: &str = "Saved messages";
/// The button that takes a message off the open list.
pub const REMOVE: &str = "Remove";

const LIST_HEIGHT: f32 = 480.0;

/// What the saved messages react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedMsg {
    /// Which messages are saved was read.
    Read,
    Open,
    Close,
    /// Go to a saved message.
    Show { room: RoomId, event: EventId },
    /// Save a message of the open room, or take it off the list.
    Set { event: EventId, saved: bool },
    /// Take a message off the open list.
    Remove { room: RoomId, event: EventId },
    /// A change ended.
    Changed(Result<(), SaveFailed>),
}

const fn send(message: SavedMsg) -> Message {
    Message::Saved(message)
}

/// The saved messages as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct SavedArea {
    vm: SavedVm,
    reminders: Arc<RemindersVm>,
    /// Why the last change did not work, for the open list.
    failed: Option<SaveFailed>,
}

impl SavedArea {
    /// Take the core's saved messages.
    pub fn show(&mut self, vm: &SavedVm) {
        self.vm = vm.clone();
    }

    /// Take the core's reminders.
    pub fn show_reminders(&mut self, reminders: Arc<RemindersVm>) {
        self.reminders = reminders;
    }

    /// Say why a change did not work, or that one did.
    pub const fn say(&mut self, failed: Option<SaveFailed>) {
        self.failed = failed;
    }

    /// Whether the list is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.vm.open
    }

    /// What to say of the reminder of `event`, while one waits.
    #[must_use]
    pub fn reminder(&self, event: &EventId) -> Option<&str> {
        let row = self.reminders.of(event).filter(|row| row.waits)?;
        Some(&row.line)
    }

    /// The line that saves `event` or takes it off the list, for its menu.
    #[must_use]
    pub fn offer(&self, event: &EventId) -> (&'static str, Message) {
        let is_saved = self.vm.is_saved(event);
        let set = SavedMsg::Set {
            event: event.clone(),
            saved: !is_saved,
        };
        (if is_saved { tr(UNSAVE) } else { tr(SAVE) }, send(set))
    }

    /// The list, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        if !self.vm.open {
            return None;
        }
        let mut rows = Column::<Element<'_, Message>>::new().spacing(4).width(Fill);
        for saved in self.vm.rows.iter().flat_map(|rows| rows.iter()) {
            rows = rows.push(saved_row(saved, self.reminders.of(&saved.event)));
        }
        if let Some(line) = self.vm.status() {
            rows = rows.push(text(line).style(look::quiet_text).boxed());
        }
        let mut card = column![text(tr(SAVED_MESSAGES)).size(20)].spacing(10);
        if let Some(failed) = self.failed {
            card = card.push(text(failed.to_string()).boxed());
        }
        let mut buttons = row![].spacing(8);
        if self.vm.failed {
            buttons = buttons.push(focusable_button(text(tr!("Try again")), send(SavedMsg::Open)));
        }
        buttons = buttons.push(focusable_button(text(tr!("Close")), send(SavedMsg::Close)));
        let card = card
            .push(scrollable(rows).height(Fit.max(LIST_HEIGHT)).boxed())
            .push(buttons.boxed());
        Some(
            container(card)
                .padding(16)
                .width(Fit.max(560))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

fn saved_row<'a>(saved: &'a SavedRow, reminder: Option<&'a ReminderRow>) -> Element<'a, Message> {
    let from = text(&*saved.from)
        .size(look::size::SMALL)
        .style(look::quiet_text);
    let from = row![from.boxed()]
        .spacing(8)
        .extend(saved.trust.map(trust::mark));
    let mut words = column![from, text(&*saved.text).size(look::size::BODY)].spacing(2);
    if let Some(reminder) = reminder {
        let line = text(&*reminder.line).size(look::size::SMALL);
        words = words.push(line.style(look::quiet_text).boxed());
    }
    let go = focusable_button(
        words,
        send(SavedMsg::Show {
            room: saved.room.clone(),
            event: saved.event.clone(),
        }),
    )
    .width(Fill)
    .padding([6, 10])
    .style(look::plain_row);
    let remove = focusable_button(
        text(tr(REMOVE)).size(look::size::SMALL),
        send(SavedMsg::Remove {
            room: saved.room.clone(),
            event: saved.event.clone(),
        }),
    )
    .style(look::ghost);
    let remind = focusable_button(
        text(tr(REMIND_ME)).size(look::size::SMALL),
        Message::Remind(RemindMsg::Open {
            room: Some(saved.room.clone()),
            event: saved.event.clone(),
        }),
    )
    .style(look::ghost);
    row![go, remind, remove].spacing(8).align_y(Center).boxed()
}
