//! What a popped-out screen's window shows (spec 017, row 78): the picture filling the window,
//! zoomable like the tile it came from, with the zoom bar and "Bring back" over it.

use iced::widget::{container, shader, stack, text};
use iced::{Element, Fill, Widget as _, alignment};
use photon_api::frames::FrameTarget;

use crate::focusable_button::focusable_button;
use crate::share_zoom::{self, ZoomableTile};
use crate::shell::Message;
use crate::stage::{Stage, StageMsg};
use crate::tile::VideoTile;
use crate::video::VideoFrames;

/// The words on the button that sends the screen back to the main window.
pub const BRING_BACK: &str = "Bring back";

/// The window for `target`: its newest picture, or a line saying the share is gone while the
/// window waits to be closed.
#[must_use]
pub fn view<'a>(
    target: &FrameTarget,
    stage: &'a Stage,
    frames: &'a VideoFrames,
) -> Element<'a, Message> {
    let Some(picture) = frames.picture(target) else {
        return container(text("This screen is no longer shared."))
            .center(Fill)
            .boxed();
    };
    let zoom = stage.zoom_of(target);
    let tile = shader(ZoomableTile::new(
        VideoTile::new(target.clone(), picture.clone()),
        target.clone(),
        zoom,
        (picture.width, picture.height),
    ))
    .width(Fill)
    .height(Fill);
    let controls = iced::widget::row![
        share_zoom::bar(target, &zoom),
        focusable_button(text(BRING_BACK), StageMsg::PutBack(target.clone())),
    ]
    .spacing(16)
    .align_y(alignment::Vertical::Center);
    let controls = container(container(controls).padding(8).style(container::rounded_box))
        .padding(12)
        .width(Fill)
        .height(Fill)
        .align_x(alignment::Horizontal::Center)
        .align_y(alignment::Vertical::Bottom);
    stack![tile, controls].boxed().map(Message::Stage).boxed()
}
