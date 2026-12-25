//! What a window filled by one screen or camera shows (spec 017, rows 78 and 79).
//!
//! A pop-out, or the main window while it is full screen. The picture fills the window,
//! zoomable like its tile, with the zoom bar, Full screen and, in a pop-out, Bring back over it.
//! A camera has no zoom, and its buttons show only under the pointer: its window is small.

use iced::widget::{container, hover, mouse_area, shader, stack, text};
use iced::{Element, Fill, Widget as _, alignment, mouse, window};
use photon_api::frames::{FrameTarget, VideoTrack};

use crate::focusable_button::focusable_button;
use crate::share_marks;
use crate::share_zoom::{self, ZoomableTile};
use crate::shell::Message;
use crate::stage::{Stage, StageMsg};
use crate::tile::VideoTile;
use crate::video::VideoFrames;
use crate::windows::Windows;

/// The words on the button that sends the screen back to the main window.
pub const BRING_BACK: &str = "Bring back";

/// The words on the full screen button: the other state from the one the window is in.
#[must_use]
pub const fn fullscreen_label(fullscreen: bool) -> &'static str {
    if fullscreen {
        "Exit full screen"
    } else {
        "Full screen"
    }
}

/// What window `id` shows for `target`.
///
/// Its newest picture, or a line saying the share is gone while the window waits to be closed.
/// A pop-out also offers Bring back. Once the mouse has rested in a full screen window, the
/// buttons and the pointer step aside.
#[must_use]
pub fn view<'a>(
    id: window::Id,
    target: &FrameTarget,
    stage: &'a Stage,
    frames: &'a VideoFrames,
    windows: &Windows,
) -> Element<'a, Message> {
    let camera = target.track == VideoTrack::Camera;
    let Some(picture) = frames.picture(target) else {
        let gone = if camera {
            "This camera is off."
        } else {
            "This screen is no longer shared."
        };
        return container(text(gone))
            .center(Fill)
            .boxed();
    };
    let zoom = stage.zoom_of(target);
    let video = VideoTile::new(target.clone(), picture.clone(), frames.gpu().clone())
        .mirrored(stage.mirrored(target))
        .seen_by(frames.sights());
    let tile: Element<'a, StageMsg> = if camera {
        shader(video).width(Fill).height(Fill).boxed()
    } else {
        let size = (picture.width, picture.height);
        let share = shader(ZoomableTile::new(video, target.clone(), zoom, size))
            .width(Fill)
            .height(Fill)
            .boxed();
        stage.with_marks(share, target, size)
    };
    let picture = mouse_area(tile).on_double_click(StageMsg::Fullscreen(target.clone()));
    if windows.is_calm(id) {
        let hidden = picture.interaction(mouse::Interaction::Hidden);
        return hidden.boxed().map(Message::Stage).boxed();
    }
    let mut controls = iced::widget::row![]
        .spacing(16)
        .align_y(alignment::Vertical::Center);
    if !camera {
        controls = controls.push(share_zoom::bar(target, &zoom));
        controls = controls.push(share_marks::button(target, stage.draws_on(target)));
    }
    controls = controls.push(
        focusable_button(
            text(fullscreen_label(windows.is_fullscreen(id))),
            StageMsg::Fullscreen(target.clone()),
        )
        .boxed(),
    );
    if windows.is_pop_out(id) {
        controls = controls
            .push(focusable_button(text(BRING_BACK), StageMsg::PutBack(target.clone())).boxed());
    }
    let controls = container(container(controls).padding(8).style(container::rounded_box))
        .padding(12)
        .width(Fill)
        .height(Fill)
        .align_x(alignment::Horizontal::Center)
        .align_y(alignment::Vertical::Bottom);
    let window: Element<'a, StageMsg> = if camera {
        hover(picture, controls).boxed()
    } else {
        stack![picture, controls].boxed()
    };
    window
        .map(Message::Stage)
        .boxed()
}
