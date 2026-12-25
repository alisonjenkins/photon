//! The line above the window's panels that says how saving a file went (backlog row B76).
//!
//! While it is about a file that was saved, it offers to open that file or to show it in its
//! folder. It stays until it is dismissed or the next one takes its place.

use iced::Center;
use iced::Element;
use iced::Widget as _;
use iced::widget::row;
use iced::widget::text;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::FilesMsg;
use crate::shell::Message;

pub const OPEN: &str = "Open file";
pub const SHOW: &str = "Show in folder";
pub const DISMISS: &str = "Dismiss";

/// `line`, with what can be done with the file it is about when there is one.
pub(crate) fn view(line: &str, about_a_file: bool) -> Element<'_, Message> {
    let button = |label, press| {
        focusable_button(text(label).size(look::size::SMALL), Message::Files(press))
            .padding([3, 10])
            .style(look::secondary)
            .boxed()
    };
    let mut shown = row![text(line)].spacing(8).align_y(Center);
    if about_a_file {
        shown = shown
            .push(button(tr(OPEN), FilesMsg::OpenSaved))
            .push(button(tr(SHOW), FilesMsg::ShowSaved));
    }
    shown.push(button(tr(DISMISS), FilesMsg::Dismiss)).boxed()
}
