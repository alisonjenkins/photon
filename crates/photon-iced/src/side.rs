//! The side panel: one page about the open room at the chat's right, such as its members.
//!
//! It is part of the chat, not a card, so the room can still be read and written in while it is
//! open. Where the chat is too narrow for both, beside a call or in a small window, the page
//! covers the chat until it is closed.
//!
//! One page shows at a time. A lane that adds a page draws its body with [`page`] and adds one
//! line to [`IcedFrontend::side_page`](crate::frontend::IcedFrontend::side_page) and one to the
//! shell's `close_side`.

use iced::Widget as _;
use iced::widget::{Row, Stack, column, container, opaque, row, scrollable, text};
use iced::{Element, Fill};

use crate::fling::fling;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::look::space;
use crate::panels::{CHAT_MIN, GAP};
use crate::shell::Message;

/// The panel's width beside the chat.
pub const WIDTH: f32 = 270.0;

/// The open page, and whether the chat has room for it.
pub struct Side<'a> {
    pub page: Element<'a, Message>,
    /// The page covers the chat instead of standing beside it.
    pub covers: bool,
}

/// Whether a chat column `width` wide, its padding included, holds the panel and still leaves
/// the chat its least width.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "f32 geometry has no overflow to guard"
)]
pub const fn fits(width: f32) -> bool {
    width >= 2.0f32.mul_add(space::CARD_PADDING, CHAT_MIN + GAP + WIDTH)
}

/// [`page_under`] with nothing over its body.
#[must_use]
pub fn page<'a>(
    title: String,
    close_label: &'static str,
    close: Message,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    page_under(title, close_label, close, None, body)
}

/// One page: its title, the button that closes it, `head`, which stays, and `body`, which
/// scrolls.
#[must_use]
pub fn page_under<'a>(
    title: String,
    close_label: &'static str,
    close: Message,
    head: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let close = focusable_button(text(close_label).size(look::size::SMALL), close)
        .padding([3, 8])
        .style(look::ghost);
    column![
        row![text(title).size(look::size::TITLE).width(Fill), close]
            .spacing(8)
            .align_y(iced::Center),
    ]
    .extend(head)
    .push(
        // The bar stands beside the page, not over the ends of its lines.
        fling(
            scrollable(container(body).width(Fill))
                .spacing(space::BESIDE_BAR)
                .height(Fill)
                .boxed(),
        ),
    )
    .spacing(8)
    .width(Fill)
    .height(Fill)
    .boxed()
}

/// `chat` with the open page beside it or over it.
///
/// The chat keeps its place in the widget tree whether a page is open or not, so opening one
/// does not lose where the timeline was scrolled to.
#[must_use]
pub fn beside<'a>(chat: Element<'a, Message>, side: Option<Side<'a>>) -> Element<'a, Message> {
    let (over, next) = match side {
        Some(side) if side.covers => (Some(side.page), None),
        Some(side) => (None, Some(side.page)),
        None => (None, None),
    };
    // Under a page Tab must not reach the chat.
    let chat = if over.is_some() {
        crate::inert::inert(chat)
    } else {
        chat
    };
    let chat = Stack::<Element<'_, Message>>::new()
        .push(chat)
        .extend(over.map(|page| {
            opaque(
                container(page)
                    .width(Fill)
                    .height(Fill)
                    .padding(space::CARD_PADDING)
                    .style(look::raised),
            )
            .boxed()
        }))
        .width(Fill)
        .height(Fill);
    Row::<Element<'_, Message>>::new()
        .push(chat.boxed())
        .extend(next.map(|page| container(page).width(WIDTH).height(Fill).boxed()))
        .spacing(GAP)
        .height(Fill)
        .boxed()
}
