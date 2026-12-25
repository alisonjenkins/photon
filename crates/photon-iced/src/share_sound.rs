//! Sharing the sound of an application with no picture (spec 021 B45): the part of the
//! share menu that lists them.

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
use photon_api::share::SharedVideo;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// As wide, with its padding, as the part above it.
const WIDTH: f32 = 204.0;
/// The menu scrolls past this height: a browser can play a stream for each of its tabs.
const MAX_HEIGHT: f32 = 320.0;

/// What the menu says while nothing makes a sound to share.
pub const NOTHING_PLAYS: &str = "No other app has sound to share right now.";

/// Whether the user shares a sound by itself.
#[must_use]
pub fn is_live(call: &CallVm) -> bool {
    let live = call.local_share.as_ref();
    live.is_some_and(|share| share.video == SharedVideo::SoundOnly)
}

/// The share menu: `pictures`, its part about screens and windows, and under it the sounds,
/// where sound can be shared by itself and nothing is shared yet.
pub fn menu<'a>(call: &CallVm, pictures: Element<'a, Message>) -> Element<'a, Message> {
    let sounds = call.share_sounds.as_deref();
    let Some(sounds) = sounds.filter(|_| call.local_share.is_none()) else {
        return pictures;
    };
    let title = text(tr!("Only the sound of"))
        .size(look::size::CAPTION)
        .style(look::faint_text);
    let mut lines = column![title.boxed()].spacing(2);
    if sounds.is_empty() {
        lines = lines.push(text(tr(NOTHING_PLAYS)).size(look::size::BODY).boxed());
    }
    let sounds = sounds
        .iter()
        .enumerate()
        .map(|(place, sound)| choice(place, sound));
    lines = lines.push(
        scrollable(column(sounds).spacing(2))
            .height(Fit.max(MAX_HEIGHT))
            .boxed(),
    );
    let sounds = container(lines.width(WIDTH)).padding(8).style(look::raised);
    column![pictures, sounds.boxed()].spacing(4).boxed()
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
    .style(look::plain_row)
    .boxed()
}

/// The words for `sound`: its name, and that it is quiet now when it is.
#[must_use]
pub fn label(sound: &ShareSoundVm) -> String {
    if sound.playing {
        sound.name.to_string()
    } else {
        tr!("{name} (paused)", name = sound.name)
    }
}
