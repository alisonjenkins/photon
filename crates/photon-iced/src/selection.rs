//! Picking several messages of the open room, to copy them as one text.
//!
//! "Select messages" in a message's menu starts it with that message picked. Every message
//! then has a box to tick, and a bar over the timeline says how many are picked. Copy, Cancel,
//! Escape and leaving the room end it.

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;

use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_checkbox;
use crate::look;
use crate::shell::Message;

/// The menu line that starts picking messages.
pub const SELECT: &str = "Select messages";
/// The button that copies the picked ones.
pub const COPY_SELECTED: &str = "Copy";
/// The button that ends the picking.
pub const STOP_SELECTING: &str = "Cancel";

/// Something about picking messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionMsg {
    /// Copy the picked messages, and end the picking.
    Copy,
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
}

impl SelectionArea {
    /// Start picking, with `event` picked.
    pub fn start(&mut self, event: EventId) {
        self.picked = Some(vec![event]);
    }

    /// End the picking, and return what was picked.
    pub fn stop(&mut self) -> Vec<EventId> {
        self.picked.take().unwrap_or_default()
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
        Some(focusable_checkbox("", picked, move |_| {
            Message::Selection(SelectionMsg::Toggle(event.clone()))
        }))
    }

    /// How many are picked, and what to do with them; `None` while nothing is being picked.
    #[must_use]
    pub fn bar(&self) -> Option<Element<'_, Message>> {
        let count = match self.picked.as_ref()?.len() {
            0 => "Tick the messages to copy".to_owned(),
            1 => "1 message picked".to_owned(),
            many => format!("{many} messages picked"),
        };
        let button = |label, message| {
            focusable_button(
                text(label).size(look::size::SMALL),
                Message::Selection(message),
            )
        };
        let bar = row![
            text(count).size(look::size::BODY).width(Fill),
            button(COPY_SELECTED, SelectionMsg::Copy).style(look::secondary),
            button(STOP_SELECTING, SelectionMsg::Stop).style(look::ghost),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        Some(container(bar).padding(8).style(look::raised).boxed())
    }
}
