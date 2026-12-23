//! The room list's filter: a button at the end of the list's heading, and the menu it opens,
//! which also hides the spaces rail and brings it back.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::row;
use iced::widget::text;
use photon_api::navigation::RoomFilter;

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// What the filter reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMsg {
    Open,
    Close,
    Pick(RoomFilter),
    /// Hide the spaces rail, or show it again.
    HideSpaces(bool),
}

/// The button's id, for the keyboard to come back to it as its menu closes.
pub const BUTTON: &str = "room-filter";

/// What the menu's last line reads while the rail is shown.
pub const HIDE_SPACES: &str = "Hide the spaces bar";
/// What it reads while the rail is hidden.
pub const SHOW_SPACES: &str = "Show the spaces bar";

/// The button, which says the filter while there is one, and under it the menu while `open`.
pub fn view<'a>(filter: RoomFilter, rail_hidden: bool, open: bool) -> Element<'a, Message> {
    let filters = filter != RoomFilter::All;
    let colour = if filters { look::ACCENT } else { look::TEXT_3 };
    let mut label = row![icons::icon(Icon::Sliders, 14.0, colour)]
        .spacing(6)
        .align_y(Center);
    if filters {
        label = label.push(
            text(filter.label())
                .size(look::size::SMALL)
                .color(look::TEXT)
                .boxed(),
        );
    }
    // A click on the button of an open menu also counts as outside the menu, so both close: a
    // toggle here would open it again.
    let press = if open {
        FilterMsg::Close
    } else {
        FilterMsg::Open
    };
    let button = focusable_button(label, Message::RoomFilter(press))
        .id(BUTTON)
        .padding([4, 8])
        .style(look::ghost);
    popover(button, open.then(|| menu(filter, rail_hidden)))
        .position(Position::Bottom)
        .gap(2)
        .on_close(Message::RoomFilter(FilterMsg::Close))
        .boxed()
}

fn menu<'a>(shown: RoomFilter, rail_hidden: bool) -> Element<'a, Message> {
    let lines = RoomFilter::ALL.into_iter().map(|filter| {
        focusable_button(
            text(filter.label()).size(look::size::SMALL),
            Message::RoomFilter(FilterMsg::Pick(filter)),
        )
        .width(Fill)
        .padding([5, 10])
        .style(if filter == shown {
            look::selected_row
        } else {
            look::plain_row
        })
        .boxed()
    });
    let spaces = focusable_button(
        text(if rail_hidden { SHOW_SPACES } else { HIDE_SPACES }).size(look::size::SMALL),
        Message::RoomFilter(FilterMsg::HideSpaces(!rail_hidden)),
    )
    .width(Fill)
    .padding([5, 10])
    .style(look::plain_row);
    container(column![column(lines).spacing(2), spaces].spacing(8))
        .width(180)
        .padding(4)
        .style(look::raised)
        .boxed()
}
