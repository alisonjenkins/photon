//! The spaces rail: the narrow column left of the room list.
//!
//! It draws nothing yet; the spaces rail itself is T031. The area exists so the shell
//! layout has its place and the lane that fills it edits only this module.

use iced::widget::column;
use iced::{Element, Shrink};

use crate::shell::Message;

/// The spaces rail as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RailArea;

impl RailArea {
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        column![].width(Shrink).into()
    }
}
