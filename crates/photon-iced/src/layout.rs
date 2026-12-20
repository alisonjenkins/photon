//! Where each area goes in the window, as the Bevy layout has it: the rail, the room list
//! and the open room side by side, with the composer and then the call stage under the
//! timeline.
//!
//! This module only places finished views. Each area draws itself in its own module, so
//! a lane that changes one area does not touch the placing.

use iced::Widget as _;
use iced::widget::{column, row};
use iced::{Element, Fill};

use crate::shell::Message;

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
}

/// Place `areas` in the window.
#[must_use]
pub fn arrange(areas: Areas<'_>) -> Element<'_, Message> {
    let chat = column![areas.timeline, areas.composer, areas.stage]
        .spacing(8)
        .width(Fill);
    column![
        areas.banner,
        areas.sign_in,
        row![areas.rail, areas.rooms, chat].spacing(16).height(Fill),
        areas.settings,
    ]
    .spacing(8)
    .boxed()
}
