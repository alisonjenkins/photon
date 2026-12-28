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
use iced::widget::tooltip;

use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::tool;

/// A menu that can be open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// Making a room or finding one, from the room list's heading.
    AddRoom,
    /// What is rarely done to the call one is in.
    Call,
    /// The user's own status, profile and accounts, from their picture.
    Own,
    /// What the line over the chat has no room for.
    Room,
    /// What goes in a message besides words, where the field has no room for a button for each.
    Write,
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
    let button = tool::tool(icon, name, press(which, open));
    beside(which, open, button, name, Position::Bottom, lines)
}

/// [`under`] with the menu over the button, for one at the window's foot.
pub fn over<'a>(
    which: Menu,
    open: Option<Menu>,
    icon: Icon,
    name: &str,
    lines: impl FnOnce() -> Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let button = tool::tool(icon, name, press(which, open));
    beside(which, open, button, name, Position::Top, lines)
}

/// [`under`] with a picture for the button, `face`, given with its size; the menu opens on the
/// side `at` of it.
pub fn under_face<'a>(
    which: Menu,
    open: Option<Menu>,
    (face, size): (Element<'a, Message>, f32),
    name: &str,
    at: Position,
    lines: impl FnOnce() -> Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let button = focusable_button(container(face).center(size + 4.0), press(which, open))
        .named(name)
        .padding(0);
    beside(which, open, button, name, at, lines)
}

/// What the button of `which` does. The click that lands on the button of an open menu also
/// counts as outside it, so both close: a toggle here would open it again.
fn press(which: Menu, open: Option<Menu>) -> Message {
    Message::Menu(if open == Some(which) {
        MenuMsg::Close
    } else {
        MenuMsg::Open(which)
    })
}

fn beside<'a>(
    which: Menu,
    open: Option<Menu>,
    button: FocusableButton<'a, Message>,
    name: &str,
    at: Position,
    lines: impl FnOnce() -> Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let is_open = open == Some(which);
    let button = button.style(if is_open {
        look::selected_row
    } else {
        look::ghost
    });
    let tip_at = match at {
        Position::Right => tooltip::Position::Right,
        Position::Top => tooltip::Position::Top,
        _ => tooltip::Position::Bottom,
    };
    let button = tool::tip(button, name.to_owned(), tip_at);
    popover(button, is_open.then(|| card(lines())))
        .position(at)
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
    let icon = icons::tinted(icon, ICON, look::quiet).boxed();
    pressed(icon, words, None, pick, false)
}

/// A [`line`] with the shortcut that does the same, if there is one, at its end.
pub fn line_with_keys<'a>(
    icon: Icon,
    words: impl text::IntoFragment<'a>,
    keys: Option<&str>,
    pick: Message,
) -> Element<'a, Message> {
    let icon = icons::tinted(icon, ICON, look::quiet).boxed();
    pressed(icon, words, keys, pick, false)
}

/// A line that is one of several to choose from, lit while it is the one `picked`. `mark`
/// stands where the icon of the others is.
pub fn choice<'a>(
    mark: Element<'a, Message>,
    words: impl text::IntoFragment<'a>,
    picked: bool,
    pick: Message,
) -> Element<'a, Message> {
    pressed(container(mark).center_x(ICON).boxed(), words, None, pick, picked)
}

/// The face of a line of any menu: `icon`, then `words`. One in `danger` takes something away,
/// and is in the colour of that.
pub fn face<'a>(icon: Icon, words: impl text::IntoFragment<'a>, danger: bool) -> Element<'a, Message> {
    let words = text(words).size(look::size::SMALL).width(Fill);
    let (tint, words): (fn(&iced::Theme) -> iced::Color, _) = if danger {
        (look::alarm, words.style(look::alarm_text))
    } else {
        (look::quiet, words)
    };
    row![icons::tinted(icon, ICON, tint), words]
        .spacing(10)
        .align_y(Center)
        .boxed()
}

/// `groups` of lines in one column, with a hairline between each two that have any.
pub fn grouped<'a>(
    groups: impl IntoIterator<Item = Vec<Element<'a, Message>>>,
) -> Column<Element<'a, Message>> {
    let mut lines = Column::new().spacing(2);
    let mut first = true;
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !std::mem::take(&mut first) {
            let hairline = container(iced::widget::Space::new())
                .width(Fill)
                .height(1)
                .style(look::hairline);
            lines = lines.push(container(hairline).padding([3, 6]).boxed());
        }
        lines = lines.extend(group);
    }
    lines
}

fn pressed<'a>(
    mark: Element<'a, Message>,
    words: impl text::IntoFragment<'a>,
    keys: Option<&str>,
    pick: Message,
    lit: bool,
) -> Element<'a, Message> {
    let keys = keys.map(|keys| {
        text(keys.to_owned())
            .size(look::size::CAPTION)
            .style(look::faint_text)
            .boxed()
    });
    let face = row![mark, text(words).size(look::size::SMALL).width(Fill)]
        .extend(keys)
        .spacing(10)
        .align_y(Center);
    focusable_button(face, Message::Menu(MenuMsg::Pick(Box::new(pick))))
        .width(Fill)
        .padding([6, 10])
        .style(look::row(lit))
        .boxed()
}
