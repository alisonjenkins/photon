//! A button that shows only its icon: its name is in a tip that opens at the pointer's rest,
//! and is what a screen reader says.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::text;
use iced::widget::tooltip;
use iced::widget::tooltip::Position;

use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// The side of the button.
pub const SIDE: f32 = 30.0;
/// The room between two of them.
pub const BETWEEN: f32 = 2.0;
/// The icon's size.
const ICON: f32 = 18.0;

/// The button that shows `icon` and is called `name`.
pub fn tool<'a>(
    icon: Icon,
    name: impl Into<String>,
    press: Message,
) -> FocusableButton<'a, Message> {
    let face = container(icons::tinted(icon, ICON, look::quiet))
        .center_x(Fill)
        .center_y(SIDE);
    focusable_button(face, press)
        .named(name)
        .width(SIDE)
        .padding(0)
        .style(look::ghost)
}

/// `control` with `words` in a tip on the side `at` of it while the pointer rests on it.
pub fn tip<'a>(
    control: impl iced::Widget<Message, iced::Theme, iced::Renderer> + 'a,
    words: impl text::IntoFragment<'a>,
    at: Position,
) -> Element<'a, Message> {
    let words = container(text(words).size(look::size::SMALL))
        .padding([4, 8])
        .style(look::raised);
    tooltip(control, words).position(at).gap(4).boxed()
}

/// A [`tool`] with its name in a tip under it.
#[must_use]
pub fn named_tool<'a>(icon: Icon, name: &str, press: Message) -> Element<'a, Message> {
    tip(tool(icon, name, press), name.to_owned(), Position::Bottom)
}
