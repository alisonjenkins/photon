//! The card in the middle of the window that asks for something before Photon can be used: the
//! sign-in form and the browser's passphrase prompt.

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::text;

use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// `lines` on the card, one below the other.
pub fn card(lines: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    let form = Column::with_children(lines)
        .spacing(8)
        .width(Fit.max(360));
    container(container(form).padding(24).style(look::raised))
        .center_x(iced::Fill)
        .padding([24, 0])
        .boxed()
}

/// What the card is about.
pub fn title<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words)
        .size(look::size::TITLE)
        .style(look::quiet_text)
        .boxed()
}

/// A field's label over it.
pub fn label(words: &str) -> Element<'_, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

/// Something that went wrong.
pub fn problem<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).style(look::alarm_text).boxed()
}

/// A button across the whole card.
pub fn wide(words: &'static str, press: Message) -> FocusableButton<'static, Message> {
    focusable_button(container(text(words)).center_x(iced::Fill), press)
        .width(iced::Fill)
        .padding(8)
}
