//! Read aloud in a message's menu, and the bar under the timeline that stops it.

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::read_aloud::ReadAloudVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The menu line that reads a message aloud.
pub const READ_ALOUD: &str = "Read aloud";
/// The bar's words while a message is read.
pub const READING: &str = "Reading a message aloud";
/// The bar's button while a message is read.
pub const STOP: &str = "Stop reading";
/// The bar's button once one could not be read.
pub const CLOSE: &str = "Dismiss";

/// Something about reading aloud.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadAloudMsg {
    /// Read this message.
    Start(EventId),
    /// Stop reading, or put the failure away.
    Stop,
}

/// What is being read, as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct ReadAloudArea {
    vm: ReadAloudVm,
}

impl ReadAloudArea {
    pub fn show(&mut self, vm: ReadAloudVm) {
        self.vm = vm;
    }

    /// The menu line for `event`; `None` where nothing can read it.
    #[must_use]
    pub fn offer(&self, event: &EventId) -> Option<(&'static str, Message)> {
        let read = Message::ReadAloud(ReadAloudMsg::Start(event.clone()));
        self.vm.offered.then_some((tr(READ_ALOUD), read))
    }

    /// The bar; `None` while nothing is read and nothing went wrong.
    #[must_use]
    pub fn bar(&self) -> Option<Element<'_, Message>> {
        let (words, button) = match (&self.vm.reading, self.vm.failure) {
            (Some(_), _) => (tr(READING).to_owned(), tr(STOP)),
            (None, Some(failure)) => (failure.to_string(), tr(CLOSE)),
            (None, None) => return None,
        };
        let button = focusable_button(
            text(button).size(look::size::SMALL),
            Message::ReadAloud(ReadAloudMsg::Stop),
        )
        .style(look::ghost);
        let words = text(words).size(look::size::BODY).width(Fill);
        Some(
            container(row![words, button].spacing(8).align_y(Alignment::Center))
                .padding([4, 10])
                .width(Fill)
                .style(look::raised)
                .boxed(),
        )
    }
}
