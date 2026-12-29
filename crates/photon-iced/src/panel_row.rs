//! One look for everything a panel offers: rows as wide as the panel, an icon and what the row
//! does at the left, and at the right a mark that says whether it opens something in place.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::row;

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::shell::Message;

/// How big the mark at the right is.
const MARK: f32 = 14.0;

/// A row that does `press`, or opens a card or another page.
pub fn panel_row<'a>(icon: Icon, words: impl Into<String>, press: Message) -> Element<'a, Message> {
    pressed(menu::face(icon, words.into(), false), press)
}

/// A row that takes something away, in the colour of that.
pub fn danger_row<'a>(icon: Icon, words: impl Into<String>, press: Message) -> Element<'a, Message> {
    pressed(menu::face(icon, words.into(), true), press)
}

/// A row that shows more right under it, or hides that again while it is `open`.
pub fn opening_row<'a>(
    icon: Icon,
    words: impl Into<String>,
    open: bool,
    press: Message,
) -> Element<'a, Message> {
    let mark = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    let face = row![
        menu::face(icon, words.into(), false),
        icons::tinted(mark, MARK, look::quiet)
    ];
    pressed(face.spacing(6).align_y(Center).boxed(), press)
}

fn pressed(face: Element<'_, Message>, press: Message) -> Element<'_, Message> {
    focusable_button(face, press)
        .width(Fill)
        .padding([6, 8])
        .style(look::plain_row)
        .boxed()
}
