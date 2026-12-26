//! Picking several messages of the open room, to copy them as one text or to delete them.
//!
//! "Select messages" in a message's menu starts it with that message picked. Every message
//! then has a box to tick, and a bar over the timeline says how many are picked. Copy, Delete,
//! Cancel, Escape and leaving the room end it.

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::delete_several::SomeNotDeleted;
use photon_text::tr;
use photon_text::trn;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::bare_checkbox;
use crate::look;
use crate::shell::Message;
use crate::timeline::DELETE_REASON_HINT;

/// The menu line that starts picking messages.
pub const SELECT: &str = "Select messages";
/// The button that copies the picked ones.
pub const COPY_SELECTED: &str = "Copy";
/// The button that ends the picking.
pub const STOP_SELECTING: &str = "Cancel";
/// The button that asks whether to delete the picked ones.
pub const DELETE_SELECTED: &str = "Delete";
/// The button that deletes them.
pub const DELETE_THEM: &str = "Delete for everyone";
/// The button that goes back to picking.
pub const KEEP_THEM: &str = "Go back";
/// Said when none of the picked ones may be deleted.
pub const NONE_DELETABLE: &str = "You can't delete any of these messages.";

/// Something about picking messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionMsg {
    /// Ask whether to delete the picked messages.
    AskDelete,
    /// Copy the picked messages, and end the picking.
    Copy,
    /// Delete the picked messages, and end the picking.
    Delete,
    /// They are deleted, or some are not.
    Deleted(Result<(), SomeNotDeleted>),
    /// Do not delete them after all, and go on picking.
    Keep,
    /// The reason for deleting them, as typed so far.
    Reason(String),
    /// Start picking, with this message picked.
    Start(EventId),
    /// End the picking.
    Stop,
    /// Pick this message, or leave it out again.
    Toggle(EventId),
}

/// The messages picked so far.
#[derive(Debug, Default)]
pub struct SelectionArea {
    /// `None` while nothing is being picked.
    picked: Option<Vec<EventId>>,
    /// The card that asks whether to delete them, while it is open.
    asking: Option<Asking>,
}

#[derive(Debug, Default)]
struct Asking {
    /// How many of them the user may delete.
    may: usize,
    reason: String,
}

impl SelectionArea {
    /// Start picking, with `event` picked.
    pub fn start(&mut self, event: EventId) {
        self.picked = Some(vec![event]);
    }

    /// End the picking, and return what was picked.
    pub fn stop(&mut self) -> Vec<EventId> {
        self.asking = None;
        self.picked.take().unwrap_or_default()
    }

    /// The messages picked so far.
    #[must_use]
    pub fn picked(&self) -> &[EventId] {
        self.picked.as_deref().unwrap_or_default()
    }

    /// Ask whether to delete the picked messages, of which the user may delete `may`.
    pub fn ask(&mut self, may: usize) {
        self.asking = Some(Asking {
            may,
            reason: String::new(),
        });
    }

    /// Close the card that asks, and go on picking. Returns the reason typed.
    pub fn keep(&mut self) -> String {
        self.asking.take().unwrap_or_default().reason
    }

    /// The reason for deleting them, as typed so far.
    pub fn because(&mut self, reason: String) {
        if let Some(asking) = &mut self.asking {
            asking.reason = reason;
        }
    }

    /// Whether the card that asks is open.
    #[must_use]
    pub const fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    /// The card that asks whether to delete the picked messages. Nothing while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let asking = self.asking.as_ref()?;
        let answer = |label, message| focusable_button(label, Message::Selection(message));
        let picked = self.picked().len();
        let card = if asking.may == 0 {
            column![
                text(tr(NONE_DELETABLE)),
                answer(tr(KEEP_THEM), SelectionMsg::Keep).style(look::secondary),
            ]
        } else {
            let title = trn!(asking.may, "Delete 1 message?", "Delete {n} messages?");
            let others = (asking.may < picked)
                .then(|| {
                    trn!(
                        picked,
                        "You picked 1. You can't delete the others.",
                        "You picked {n}. You can't delete the others."
                    )
                })
                .map(text);
            column![
                text(title).size(18),
                others,
                text_input(tr(DELETE_REASON_HINT), &asking.reason)
                    .on_input(|reason| Message::Selection(SelectionMsg::Reason(reason)))
                    .on_submit(Message::Selection(SelectionMsg::Delete)),
                row![
                    answer(tr(DELETE_THEM), SelectionMsg::Delete).style(look::danger),
                    answer(tr(KEEP_THEM), SelectionMsg::Keep).style(look::secondary),
                ]
                .spacing(8),
                text(tr!("Deleting cannot be undone.")).size(12),
            ]
        };
        Some(card.spacing(12).width(420).boxed())
    }

    /// Pick `event`, or leave it out again. Nothing while nothing is being picked.
    pub fn toggle(&mut self, event: EventId) {
        let Some(picked) = &mut self.picked else {
            return;
        };
        if let Some(at) = picked.iter().position(|one| *one == event) {
            picked.remove(at);
        } else {
            picked.push(event);
        }
    }

    /// Whether messages are being picked.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.picked.is_some()
    }

    /// The box that picks `event`; `None` while nothing is being picked.
    #[must_use]
    pub fn tick<'a>(&self, event: &EventId) -> Option<Element<'a, Message>> {
        let picked = self.picked.as_ref()?.contains(event);
        let event = event.clone();
        Some(bare_checkbox(tr!("Pick this message"), picked, move |_| {
            Message::Selection(SelectionMsg::Toggle(event.clone()))
        }))
    }

    /// How many are picked, and what to do with them; `None` while nothing is being picked.
    #[must_use]
    pub fn bar(&self) -> Option<Element<'_, Message>> {
        let count = match self.picked.as_ref()?.len() {
            0 => tr!("Tick the messages to copy or delete").to_owned(),
            many => trn!(many, "1 message picked", "{n} messages picked"),
        };
        let button = |label, message| {
            focusable_button(
                text(label).size(look::size::SMALL),
                Message::Selection(message),
            )
        };
        let bar = row![
            text(count).size(look::size::BODY).width(Fill),
            button(tr(COPY_SELECTED), SelectionMsg::Copy).style(look::secondary),
            button(tr(DELETE_SELECTED), SelectionMsg::AskDelete).style(look::secondary),
            button(tr(STOP_SELECTING), SelectionMsg::Stop).style(look::ghost),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        Some(container(bar).padding(8).style(look::raised).boxed())
    }
}
