//! The small menus that open next to the button they belong to, one at a time: a button, and
//! the card of lines that is open or not.
//!
//! A new one is a value of [`Menu`], a button from [`under`] and the lines it holds.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::Center;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::row;
use iced::widget::text;

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::tool;

/// A menu that can be open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// What the line over the chat has no room for.
    Room,
}

/// Something about these menus.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuMsg {
    /// Close the open one.
    Close,
    /// Open this one.
    Open(Menu),
    /// A line was pressed: close the menu and do what the line says.
    Pick(Box<Message>),
}

/// How wide a menu is.
const WIDTH: f32 = 220.0;
/// An icon's size in a line.
const ICON: f32 = 16.0;
/// The room between a button and its menu.
const GAP: f32 = 4.0;

/// The button `icon`, called `name`, that opens `which`; and under it that menu's `lines`, if
/// it is the one that is `open`.
pub fn under<'a>(
    which: Menu,
    open: Option<Menu>,
    icon: Icon,
    name: &str,
    lines: impl FnOnce() -> Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let is_open = open == Some(which);
    // The click that lands on the button of an open menu also counts as outside it, so both
    // close: a toggle here would open it again.
    let press = Message::Menu(if is_open {
        MenuMsg::Close
    } else {
        MenuMsg::Open(which)
    });
    let button = tool::tool(icon, name, press).style(if is_open {
        look::selected_row
    } else {
        look::ghost
    });
    let button = tool::tip(button, name.to_owned(), iced::widget::tooltip::Position::Bottom);
    popover(button, is_open.then(|| card(lines())))
        .position(Position::Bottom)
        .gap(GAP)
        .on_close(Message::Menu(MenuMsg::Close))
        .boxed()
}

fn card(lines: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    container(Column::with_children(lines).spacing(2))
        .width(WIDTH)
        .padding(4)
        .style(look::raised)
        .boxed()
}

/// A line of a menu: `icon`, and `words`, which say what `pick` does.
pub fn line<'a>(icon: Icon, words: impl text::IntoFragment<'a>, pick: Message) -> Element<'a, Message> {
    let face = row![
        icons::tinted(icon, ICON, look::quiet),
        text(words).size(look::size::SMALL),
    ]
    .spacing(10)
    .align_y(Center);
    focusable_button(face, Message::Menu(MenuMsg::Pick(Box::new(pick))))
        .width(Fill)
        .padding([6, 10])
        .style(look::plain_row)
        .boxed()
}
