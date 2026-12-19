//! Where each area goes in the window, as the Bevy layout has it: the rail, the room list
//! and the open room side by side, with the composer and then the call stage under the
//! timeline.
//!
//! This module only places finished views. Each area draws itself in its own module, so
//! a lane that changes one area does not touch the placing.

use iced::widget::{column, container, mouse_area, opaque, row, stack, text};
use iced::{Element, Fill};

use crate::focusable_button::focusable_button;
use crate::panels::{PanelMsg, RoomsPlace, toggle_label};
use crate::shell::Message;

/// How wide the handle between the room list and the timeline is.
const HANDLE: f32 = 6.0;

/// The drawn views of every area, ready to place.
pub struct Areas<'a> {
    pub banner: Element<'a, Message>,
    pub sign_in: Element<'a, Message>,
    pub rail: Element<'a, Message>,
    pub rooms: Element<'a, Message>,
    pub timeline: Element<'a, Message>,
    pub composer: Element<'a, Message>,
    pub stage: Element<'a, Message>,
    pub settings: Element<'a, Message>,
    /// Where the room list goes in this window.
    pub place: RoomsPlace,
}

/// Place `areas` in the window.
#[must_use]
pub fn arrange(areas: Areas<'_>) -> Element<'_, Message> {
    let toggle = focusable_button(
        text(toggle_label(areas.place)),
        panel(PanelMsg::ToggleRooms),
    );
    let chat = column![toggle, areas.timeline, areas.composer, areas.stage]
        .spacing(8)
        .width(Fill);
    let body: Element<'_, Message> = match areas.place {
        RoomsPlace::Column(width) => row![
            areas.rail,
            container(areas.rooms).width(width),
            handle(),
            chat
        ]
        .spacing(16)
        .height(Fill)
        .into(),
        RoomsPlace::Hidden | RoomsPlace::Drawer { open: false, .. } => {
            row![areas.rail, chat].spacing(16).height(Fill).into()
        }
        RoomsPlace::Drawer { open: true, width } => {
            let under = row![areas.rail, chat].spacing(16).height(Fill);
            let drawer = row![
                opaque(
                    container(areas.rooms)
                        .width(width)
                        .height(Fill)
                        .padding(8)
                        .style(container::bordered_box)
                ),
                mouse_area(container(text("")).width(Fill).height(Fill))
                    .on_press(panel(PanelMsg::CloseDrawer)),
            ];
            stack![under, drawer].height(Fill).into()
        }
    };
    column![areas.banner, areas.sign_in, body, areas.settings]
        .spacing(8)
        .into()
}

/// The strip between the room list and the timeline that drags the list's width.
fn handle<'a>() -> Element<'a, Message> {
    mouse_area(container(text("")).width(HANDLE).height(Fill))
        .on_press(panel(PanelMsg::Grab))
        .interaction(iced::mouse::Interaction::ResizingHorizontally)
        .into()
}

const fn panel(message: PanelMsg) -> Message {
    Message::Panels(message)
}
