//! The whole call in one small window, to keep beside other work (spec 021 C10).
//!
//! It shows one cell of the stage large: the user's pick, a shared screen or whoever speaks,
//! with the microphone, the camera and Leave under it. The main window keeps its stage, so
//! closing this one loses nothing.

use iced::widget::{column, container, responsive, shader, text};
use iced::{Element, Event, Fill, Size, Task, Widget as _, event, window};
use photon_api::calls::CallVm;
use photon_api::frames::VideoTrack;
use photon_text::tr;

use crate::call::status_line;
use crate::call_bar;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::stage::{Slot, Stage, StageMsg, tile_vm};
use crate::tile::VideoTile;
use crate::tile_chrome::EDGE;
use crate::tile_chrome::INNER_RADIUS;
use crate::tile_chrome::{Faces, TileChrome};
use crate::video::VideoFrames;

/// The window's title, which a compositor's window rules can go by.
pub const TITLE: &str = "Call \u{b7} Photon";
/// Opens the window, from beside the call's status.
pub const OPEN: &str = "Small window";
/// Closes it again.
pub const CLOSE: &str = "Close small window";

const SIZE: Size = Size::new(400.0, 320.0);
/// The controls in one row, and a face over them.
const LEAST: Size = Size::new(290.0, 200.0);

/// The window as it opens: small, and over other windows where the platform allows that.
///
/// Wayland does not. There a tiling compositor such as niri floats a window that
/// opens at a fixed size, so it opens as one, and [`free`] follows once it is on screen.
#[must_use]
pub fn settings() -> window::Settings {
    window::Settings {
        size: SIZE,
        min_size: Some(SIZE),
        max_size: Some(SIZE),
        level: window::Level::AlwaysOnTop,
        // The shell answers the close request: only this window goes.
        exit_on_close_request: false,
        ..window::Settings::default()
    }
}

/// Lets window `id` be resized.
pub fn free(id: window::Id) -> Task<Message> {
    Task::batch([
        window::set_min_size(id, Some(LEAST)),
        window::set_max_size(id, None),
    ])
}

/// The focus reaching a window, which it does once the window is on screen.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shape `listen_with` takes"
)]
pub fn focused(event: Event, _: event::Status, id: window::Id) -> Option<Message> {
    matches!(event, Event::Window(window::Event::Focused))
        .then_some(Message::Stage(StageMsg::Focused(id)))
}

/// The button that opens the window, or closes it while it is `open`.
#[must_use]
pub fn opener<'a>(open: bool) -> Element<'a, StageMsg> {
    let words = if open { tr(CLOSE) } else { tr(OPEN) };
    focusable_button(text(words).size(look::size::SMALL), StageMsg::CallWindow)
        .padding([2, 8])
        .style(look::ghost)
        .boxed()
}

/// The window for `call`: the cell `focus` over `controls`, or how the call stands while it
/// is not up.
#[must_use]
pub fn view<'a>(
    call: &CallVm,
    focus: Option<Slot>,
    stage: &'a Stage,
    frames: &'a VideoFrames,
    faces: &Faces,
    controls: Element<'a, Message>,
) -> Element<'a, Message> {
    if !call_bar::is_up(&call.status) {
        return container(text(status_line(&call.status))).center(Fill).boxed();
    }
    let shown = focus.map_or_else(
        || {
            container(text(tr!("Nobody else is here yet.")).style(look::faint_text))
                .center(Fill)
                .boxed()
        },
        |slot| cell(slot, call, stage, frames, faces),
    );
    column![shown, container(controls).center_x(Fill)]
        .spacing(8)
        .padding(8)
        .boxed()
}

fn cell<'a>(
    slot: Slot,
    call: &CallVm,
    stage: &'a Stage,
    frames: &'a VideoFrames,
    faces: &Faces,
) -> Element<'a, Message> {
    let tile = tile_vm(&slot, &call.participants, stage.reactions());
    let face = faces.get(slot.user()).cloned();
    responsive(move |size| {
        let picture = match &slot {
            Slot::Video(target) => frames.picture(target).map(|picture| {
                let video = VideoTile::new(target.clone(), picture.clone(), frames.gpu().clone())
                    .mirrored(stage.mirrored(target))
                    .seen_by(frames.sights())
                    .aside();
                let video = if target.track == VideoTrack::Camera {
                    video.filling(INNER_RADIUS)
                } else {
                    video
                };
                shader(video).width(Fill).height(Fill).boxed()
            }),
            Slot::Person(_) => None,
        };
        TileChrome::of(&tile).into_view(stage.look(), picture, face.as_ref(), EDGE.mul_add(-2.0, size.height))
    })
    .boxed()
}
