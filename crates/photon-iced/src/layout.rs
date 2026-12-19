//! Where each area's view goes in the window: the room list (with the spaces rail) beside or
//! above the chat, and in a call the stage between them, as [`crate::panels`] decides.
//!
//! This module only places finished views. Each area draws itself in its own module, so
//! a lane that changes one area does not touch the placing.

use iced::widget::{Space, column, container, mouse_area, opaque, row, stack, text};
use iced::{Element, Fill, FillPortion};

use crate::focusable_button::focusable_button;
use crate::panels::{Divider, GAP, PanelMsg, Placed, Rooms, Stage, toggle_label};
use crate::shell::Message;

/// The room list's share of a narrow window's height above the chat, as Bevy's.
const ROOMS_ABOVE_SHARE: u16 = 38;
/// The stage's share of a narrow window's height above the chat in a call, as Bevy's.
const STAGE_ABOVE_SHARE: u16 = 55;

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
    /// Where the panels go in this window.
    pub placed: Placed,
}

/// Place `areas` in the window.
#[must_use]
pub fn arrange(areas: Areas<'_>) -> Element<'_, Message> {
    let placed = areas.placed;
    let toggle: Element<'_, Message> = focusable_button(
        text(toggle_label(placed.rooms)),
        panel(PanelMsg::ToggleRooms),
    )
    .into();
    // The spaces rail goes with the room list, as in Bevy: hidden, above or in the drawer
    // together.
    let rooms: Element<'_, Message> = row![areas.rail, areas.rooms].spacing(8).width(Fill).into();
    // Out of a call the call area (its status line and the join button) sits under the
    // composer; while one is held it is the stage, placed beside or above the chat.
    let (stage, foot) = if placed.stage.is_some() {
        (Some(areas.stage), None)
    } else {
        (None, Some(areas.stage))
    };
    let stage = || or_space(stage);
    // The button heads the chat, as Bevy's header button does; while the drawer covers the
    // chat it heads the drawer instead, so it is never under it.
    let (chat, rooms): (Element<'_, Message>, Option<Element<'_, Message>>) = match placed.rooms {
        Rooms::Drawer => {
            let chat = column![areas.timeline, areas.composer]
                .push(foot)
                .spacing(8)
                .width(Fill)
                .height(Fill);
            let over = column![toggle, rooms].spacing(8);
            (stack![chat, drawer(over.into())].into(), None)
        }
        Rooms::Hidden | Rooms::Away => (
            chat_column([toggle, areas.timeline, areas.composer], foot),
            None,
        ),
        Rooms::Column(_) | Rooms::Above => (
            chat_column([toggle, areas.timeline, areas.composer], foot),
            Some(rooms),
        ),
    };
    let body: Element<'_, Message> = match (placed.stage, placed.rooms, rooms) {
        (None, Rooms::Above, Some(rooms)) => column![
            container(rooms).height(FillPortion(ROOMS_ABOVE_SHARE)),
            container(chat).height(FillPortion(100 - ROOMS_ABOVE_SHARE)),
        ]
        .spacing(GAP)
        .height(Fill)
        .into(),
        (Some(Stage::Above), _, _) => column![
            container(stage()).height(FillPortion(STAGE_ABOVE_SHARE)),
            container(chat).height(FillPortion(100 - STAGE_ABOVE_SHARE)),
        ]
        .spacing(GAP)
        .height(Fill)
        .into(),
        (place, _, rooms) => {
            let mut line = row![].height(Fill);
            if let (Some(rooms), Rooms::Column(width)) = (rooms, placed.rooms) {
                line = line
                    .push(container(rooms).width(width).height(Fill))
                    .push(handle(Divider::Rooms));
            }
            match (place, placed.chat_handle()) {
                (Some(Stage::Beside { .. }), Some(chat_width)) => line
                    .push(container(stage()).width(Fill).height(Fill))
                    .push(handle(Divider::Chat))
                    .push(container(chat).width(chat_width).height(Fill)),
                (Some(Stage::Beside { chat_width }), None) => line
                    .push(container(stage()).width(Fill).height(Fill))
                    .push(Space::new().width(GAP))
                    .push(container(chat).width(chat_width).height(Fill)),
                _ => line.push(chat),
            }
            .into()
        }
    };
    column![areas.banner, areas.sign_in, body, areas.settings]
        .spacing(8)
        .into()
}

/// `element`, or nothing where there is none.
fn or_space(element: Option<Element<'_, Message>>) -> Element<'_, Message> {
    element.unwrap_or_else(|| Space::new().into())
}

/// The chat: the room list's button over the timeline and the composer, and under them the
/// call area out of a call.
fn chat_column<'a>(
    parts: [Element<'a, Message>; 3],
    foot: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    iced::widget::Column::with_children(parts)
        .push(foot)
        .spacing(8)
        .width(Fill)
        .height(Fill)
        .into()
}

/// The room list over the chat, taking its clicks.
fn drawer(rooms: Element<'_, Message>) -> Element<'_, Message> {
    opaque(
        container(rooms)
            .width(Fill)
            .height(Fill)
            .padding(8)
            .style(container::bordered_box),
    )
}

/// The gap that drags the panel beside it.
fn handle<'a>(divider: Divider) -> Element<'a, Message> {
    mouse_area(Space::new().width(GAP).height(Fill))
        .on_press(panel(PanelMsg::Grab(divider)))
        .interaction(iced::mouse::Interaction::ResizingHorizontally)
        .into()
}

const fn panel(message: PanelMsg) -> Message {
    Message::Panels(message)
}
