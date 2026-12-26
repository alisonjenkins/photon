//! The video that is shown to the call, over the pictures of the people in it: an offer to
//! watch it, and once this user does, the video itself.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::FillPortion;
use iced::Widget as _;
use iced::widget::Space;
use iced::widget::button::Status;
use iced::widget::button::Style;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::timeline::Attachment;
use photon_api::watch_together::SharedFile;
use photon_api::watch_together::TogetherVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;
use crate::video_messages::VideosArea;

/// The button on a video of the chat, while this user is in the call of its room.
pub const SHOW: &str = "Watch together";

/// What watching together reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TogetherMsg {
    /// Show the call the video that came with this message.
    Show(EventId),
    /// Watch what is shown, or watch it no longer.
    Watch(bool),
}

/// `call` with the video shown to it, if there is one, above. The people keep a third of the
/// room beside it.
#[must_use]
pub fn over<'a>(
    call: Element<'a, Message>,
    shown: Option<&'a TogetherVm>,
    videos: &'a VideosArea,
    pictures: &'a Pictures,
) -> Element<'a, Message> {
    // Always a column, so that what the call's widgets keep outlives a video that comes or goes.
    let Some(shown) = shown.filter(|_| videos.can_play) else {
        return column![Space::new().boxed(), call].boxed();
    };
    let line = line(shown);
    let top = match &shown.file {
        SharedFile::Ready(video @ Attachment::Video { .. }) if shown.joined => {
            column![line, videos.large(video, pictures)]
                .spacing(6)
                .height(FillPortion(2))
                .boxed()
        }
        _ => line,
    };
    let call = container(call).width(Fill).height(FillPortion(1));
    column![top, call.boxed()].spacing(8).boxed()
}

/// Who shows what, and the button to watch it or to stop.
fn line<'a>(shown: &TogetherVm) -> Element<'a, Message> {
    let name: Arc<str> = match &shown.file {
        SharedFile::Ready(Attachment::Video { name, .. }) => Arc::clone(name),
        _ => Arc::from(tr!("a video")),
    };
    let host = fallback_name(&shown.host);
    let says = match (&shown.file, shown.hosting) {
        (SharedFile::Unreadable, _) => tr!("{host} shows a video that can't be read here.", host = host),
        (_, true) => tr!("You show {name}", name = name),
        (_, false) => tr!("{host} shows {name}", host = host, name = name),
    };
    let button = |label: &'static str, on, style: fn(&iced::Theme, Status) -> Style| {
        focusable_button(
            text(label).size(look::size::SMALL),
            Message::Together(TogetherMsg::Watch(on)),
        )
        .padding([4, 10])
        .style(style)
        .boxed()
    };
    let press = match (shown.joined, shown.hosting, &shown.file) {
        (true, true, _) => Some(button(tr!("Stop for everyone"), false, look::secondary)),
        (true, false, _) => Some(button(tr!("Stop watching"), false, look::secondary)),
        (false, _, SharedFile::Unreadable) => None,
        (false, ..) => Some(button(tr!("Watch"), true, look::primary)),
    };
    row![text(says).size(look::size::BODY).boxed()]
        .extend(press)
        .spacing(10)
        .align_y(Center)
        .boxed()
}
