//! Joining a call from a second device (spec 021 B29): it joins silent, so the two do not echo,
//! and a card right above the sound control says why.

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// Why this device is silent.
pub const WHY: &str = "You are in this call on another device too, so this one is silent.";
/// The button that has this device heard and playing after all.
pub const USE_THIS: &str = "Use sound here";

/// `sound`, the control that ends the silence, with the card above it while `open`.
pub fn over(sound: Element<'_, Message>, open: bool) -> Element<'_, Message> {
    popover(sound, open.then(card))
        .position(popover::Position::Top)
        .gap(MENU_GAP)
        .on_close(Message::CallBar(CallBarMsg::CloseMenu))
        .boxed()
}

fn card<'a>() -> Element<'a, Message> {
    let press = |label, message| {
        focusable_button(
            text(label).size(look::size::SMALL),
            Message::CallBar(message),
        )
        .padding([4, 10])
    };
    let buttons = row![
        press(tr!("OK"), CallBarMsg::CloseMenu).style(look::primary),
        press(tr(USE_THIS), CallBarMsg::ToggleDeafen).style(look::ghost),
    ]
    .spacing(8);
    container(column![text(tr(WHY)).size(look::size::BODY), buttons].spacing(8))
        .padding(10)
        .width(280)
        .style(look::raised)
        .boxed()
}
