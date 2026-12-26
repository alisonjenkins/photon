//! Sharing a second camera beside the user's own (spec 021 B46): the part of the share menu that
//! lists the cameras. The others see it as they see a shared screen.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::text;
use iced::widget::text::Ellipsis;
use iced::widget::text::Wrapping;
use photon_api::calls::CallDevice;
use photon_api::calls::CallVm;
use photon_api::share::SharedVideo;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// As wide, with its padding, as the part above it.
const WIDTH: f32 = 204.0;

/// Whether the user shares a camera this way.
#[must_use]
pub fn is_live(call: &CallVm) -> bool {
    let live = call.local_share.as_ref();
    live.is_some_and(|share| matches!(share.video, SharedVideo::Camera { .. }))
}

/// The share menu's `pictures`, its part about screens and windows, and under it the cameras,
/// where there are any and nothing is shared yet.
pub fn menu<'a>(call: &CallVm, pictures: Element<'a, Message>) -> Element<'a, Message> {
    if call.local_share.is_some() || call.share_cameras.is_empty() {
        return pictures;
    }
    let title = text(tr!("Another camera"))
        .size(look::size::CAPTION)
        .style(look::faint_text);
    let cameras = call
        .share_cameras
        .iter()
        .enumerate()
        .map(|(place, camera)| choice(place, camera));
    let lines = column![title.boxed(), column(cameras).spacing(2).boxed()].spacing(2);
    let cameras = container(lines.width(WIDTH)).padding(8).style(look::raised);
    column![pictures, cameras.boxed()].spacing(4).boxed()
}

fn choice<'a>(place: usize, camera: &CallDevice) -> Element<'a, Message> {
    focusable_button(
        text(camera.label.to_string())
            .size(look::size::BODY)
            .wrapping(Wrapping::None)
            .ellipsis(Ellipsis::End),
        Message::CallBar(CallBarMsg::ShareCamera(place)),
    )
    .width(Fill)
    .padding([6, 10])
    .style(look::plain_row)
    .boxed()
}
