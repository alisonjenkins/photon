//! The soundboard (spec 021 B3): the control in the call bar, and the sounds above it.

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use photon_api::sounds::BoardSound;

use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::call_bar::Style;
use crate::call_bar::control;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// The sounds in one row of the menu.
const PER_ROW: usize = 2;
const SOUND_WIDTH: f32 = 130.0;

/// The control that opens the sounds right above itself. They stay open while sounds are
/// played, one after another; a click outside closes them.
pub fn board<'a>(open: bool, muted: bool) -> Element<'a, Message> {
    let toggle = if open {
        // The click also counts as outside the menu, so both close it.
        CallBarMsg::CloseMenu
    } else {
        CallBarMsg::Menu(BarMenu::Soundboard)
    };
    popover(
        control(Icon::Music, "Soundboard", toggle, Style::Quiet),
        open.then(|| if muted { unmute_first() } else { sounds() }),
    )
    .position(popover::Position::Top)
    .gap(MENU_GAP)
    .on_close(Message::CallBar(CallBarMsg::CloseMenu))
    .boxed()
}

fn sounds<'a>() -> Element<'a, Message> {
    let rows = BoardSound::ALL.chunks(PER_ROW).map(|chunk| {
        row(chunk.iter().map(|sound| {
            focusable_button(
                text(sound.label()).size(look::size::BODY),
                Message::CallBar(CallBarMsg::PlaySound(*sound)),
            )
            .width(SOUND_WIDTH)
            .padding([6, 10])
            .style(look::secondary)
            .boxed()
        }))
        .spacing(6)
        .boxed()
    });
    container(column(rows).spacing(6))
        .padding(8)
        .style(look::raised)
        .boxed()
}

/// The sounds go out with the microphone, so with it off there is nothing to pick.
fn unmute_first<'a>() -> Element<'a, Message> {
    container(text("Unmute your microphone to play sounds.").size(look::size::BODY))
        .padding(10)
        .style(look::raised)
        .boxed()
}
