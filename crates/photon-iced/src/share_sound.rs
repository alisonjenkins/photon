//! Sharing the sound of an application with no picture (spec 021 B45): the menu beside the share
//! button.

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text::Ellipsis;
use iced::widget::text::Wrapping;
use photon_api::calls::CallVm;
use photon_api::share::ShareSoundVm;

use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::call_bar::SHARE_SOUND_MENU;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

const WIDTH: f32 = 280.0;
/// The menu scrolls past this height: a browser can play a stream for each of its tabs.
const MAX_HEIGHT: f32 = 320.0;

/// What the menu says while nothing makes a sound to share.
pub const NOTHING_PLAYS: &str = "No other app has sound to share right now.";

/// The menu, where sound can be shared by itself and nothing is shared yet.
#[must_use]
pub fn menu(call: &CallVm) -> Option<(BarMenu, &'static str)> {
    (call.share_sounds.is_some() && call.local_share.is_none())
        .then_some((BarMenu::ShareSound, SHARE_SOUND_MENU))
}

/// The menu's card while it is the `open` one.
pub fn card<'a>(call: &CallVm, open: Option<BarMenu>) -> Option<Element<'a, Message>> {
    menu(call).filter(|(menu, _)| open == Some(*menu))?;
    let sounds = call.share_sounds.as_deref()?;
    let mut lines =
        column![text("Share only the sound of").size(look::size::SMALL).boxed()].spacing(6);
    if sounds.is_empty() {
        lines = lines.push(text(NOTHING_PLAYS).size(look::size::BODY).boxed());
    }
    let sounds = sounds
        .iter()
        .enumerate()
        .map(|(place, sound)| choice(place, sound));
    lines = lines.push(
        scrollable(column(sounds).spacing(4))
            .height(Fit.max(MAX_HEIGHT))
            .boxed(),
    );
    let card = container(lines.width(WIDTH)).padding(10).style(look::raised);
    Some(card.boxed())
}

fn choice<'a>(place: usize, sound: &ShareSoundVm) -> Element<'a, Message> {
    focusable_button(
        text(label(sound))
            .size(look::size::BODY)
            .wrapping(Wrapping::None)
            .ellipsis(Ellipsis::End),
        Message::CallBar(CallBarMsg::ShareSound(place)),
    )
    .width(Fill)
    .padding([6, 10])
    .style(look::ghost)
    .boxed()
}

/// The words for `sound`: its name, and that it is quiet now when it is.
#[must_use]
pub fn label(sound: &ShareSoundVm) -> String {
    if sound.playing {
        sound.name.to_string()
    } else {
        format!("{} (paused)", sound.name)
    }
}
