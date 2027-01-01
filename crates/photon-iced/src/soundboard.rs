//! The soundboard (spec 021 B3): the control in the call bar, and the sounds above it.

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use photon_api::sounds::BoardSound;
use photon_api::sounds::OwnSoundVm;
use photon_text::tr;

use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::call_bar::opener;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// The sounds in one row of the menu.
const PER_ROW: usize = 2;
const SOUND_WIDTH: f32 = 130.0;

/// The control that opens the sounds right above itself. They stay open while sounds are
/// played, one after another; a click outside closes them. The user's `own` come last.
///
/// `None` in a browser, which sends the microphone itself: only the user would hear the sounds.
pub fn board<'a>(open: bool, muted: bool, own: &[OwnSoundVm]) -> Option<Element<'a, Message>> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let toggle = if open {
        // The click also counts as outside the menu, so both close it.
        CallBarMsg::CloseMenu
    } else {
        CallBarMsg::Menu(BarMenu::Soundboard)
    };
    let board = popover(
        opener(Icon::Music, tr!("Soundboard"), toggle, open),
        open.then(|| card(muted, own)),
    )
    .position(popover::Position::Top)
    .gap(MENU_GAP)
    .on_close(Message::CallBar(CallBarMsg::CloseMenu));
    Some(board.boxed())
}

/// The sounds to pick from, unless nobody would hear them.
pub fn card<'a>(muted: bool, own: &[OwnSoundVm]) -> Element<'a, Message> {
    if muted { unmute_first() } else { sounds(own) }
}

fn sounds<'a>(own: &[OwnSoundVm]) -> Element<'a, Message> {
    let built_in = BoardSound::ALL.iter().map(|sound| (*sound, sound.label().to_owned()));
    let own = own.iter().map(|own| (own.sound, own.name.to_string()));
    let all: Vec<_> = built_in.chain(own).collect();
    let rows = all.chunks(PER_ROW).map(|chunk| {
        row(chunk.iter().map(|(sound, name)| {
            focusable_button(
                text(name.clone()).size(look::size::BODY),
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
    container(text(tr!("Unmute your microphone to play sounds.")).size(look::size::BODY))
        .padding(10)
        .style(look::raised)
        .boxed()
}
